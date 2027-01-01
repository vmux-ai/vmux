use bevy_ecs::prelude::Message;
use vmux_api::{BinEvent, UiEvent};

use crate::state::{OperationKey, OperationKind, Provider, SelectionKey};

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct ToolsRefreshRequest {
    pub refresh: bool,
}

impl BinEvent for ToolsRefreshRequest {
    const ID: &'static str = "tools_refresh@1";
    const NAME: &'static str = "tools_refresh";
    const PERMISSION: &'static str = "ToolsRefreshRequest";
}

impl UiEvent for ToolsRefreshRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct OpenRequest {
    pub path: String,
}

impl BinEvent for OpenRequest {
    const ID: &'static str = "tool_open@1";
    const NAME: &'static str = "tool_open";
    const PERMISSION: &'static str = "ToolOpenRequest";
}

impl UiEvent for OpenRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolsNavigateRequest {
    pub url: String,
}

impl BinEvent for ToolsNavigateRequest {
    const ID: &'static str = "tools_navigate@1";
    const NAME: &'static str = "tools_navigate";
    const PERMISSION: &'static str = "ToolsNavigateRequest";
}

impl UiEvent for ToolsNavigateRequest {}

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct ToolsFilterRequest {
    pub query: String,
}

impl BinEvent for ToolsFilterRequest {
    const ID: &'static str = "tools_filter@1";
    const NAME: &'static str = "tools_filter";
    const PERMISSION: &'static str = "ToolsFilterRequest";
}

impl UiEvent for ToolsFilterRequest {}

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct ToolsViewModeRequest {
    pub grid: bool,
}

impl BinEvent for ToolsViewModeRequest {
    const ID: &'static str = "tools_view_mode@1";
    const NAME: &'static str = "tools_view_mode";
    const PERMISSION: &'static str = "ToolsViewModeRequest";
}

impl UiEvent for ToolsViewModeRequest {}

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct ToolsSelectRequest {
    pub selection: Option<SelectionKey>,
}

impl BinEvent for ToolsSelectRequest {
    const ID: &'static str = "tools_select@1";
    const NAME: &'static str = "tools_select";
    const PERMISSION: &'static str = "ToolsSelectRequest";
}

impl UiEvent for ToolsSelectRequest {}

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct ToolsConfirmExtensionRequest {
    pub id: Option<String>,
}

impl BinEvent for ToolsConfirmExtensionRequest {
    const ID: &'static str = "tools_confirm_extension@1";
    const NAME: &'static str = "tools_confirm_extension";
    const PERMISSION: &'static str = "ToolsConfirmExtensionRequest";
}

impl UiEvent for ToolsConfirmExtensionRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct InstallRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for InstallRequest {
    const ID: &'static str = "tool_install@1";
    const NAME: &'static str = "tool_install";
    const PERMISSION: &'static str = "ToolInstallRequest";
}

impl UiEvent for InstallRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct UpdateRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for UpdateRequest {
    const ID: &'static str = "tool_update@1";
    const NAME: &'static str = "tool_update";
    const PERMISSION: &'static str = "ToolUpdateRequest";
}

impl UiEvent for UpdateRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct UninstallRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for UninstallRequest {
    const ID: &'static str = "tool_uninstall@1";
    const NAME: &'static str = "tool_uninstall";
    const PERMISSION: &'static str = "ToolUninstallRequest";
}

impl UiEvent for UninstallRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ForgetRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for ForgetRequest {
    const ID: &'static str = "tool_forget@1";
    const NAME: &'static str = "tool_forget";
    const PERMISSION: &'static str = "ToolForgetRequest";
}

impl UiEvent for ForgetRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct AdoptRequest {
    pub provider: Provider,
    pub id: String,
    pub value: String,
}

impl BinEvent for AdoptRequest {
    const ID: &'static str = "tool_adopt@1";
    const NAME: &'static str = "tool_adopt";
    const PERMISSION: &'static str = "ToolAdoptRequest";
}

impl UiEvent for AdoptRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct LinkRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for LinkRequest {
    const ID: &'static str = "tool_link@1";
    const NAME: &'static str = "tool_link";
    const PERMISSION: &'static str = "ToolLinkRequest";
}

impl UiEvent for LinkRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct UnlinkRequest {
    pub provider: Provider,
    pub id: String,
}

impl BinEvent for UnlinkRequest {
    const ID: &'static str = "tool_unlink@1";
    const NAME: &'static str = "tool_unlink";
    const PERMISSION: &'static str = "ToolUnlinkRequest";
}

impl UiEvent for UnlinkRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct ApplyRequest {
    pub provider: Provider,
}

impl BinEvent for ApplyRequest {
    const ID: &'static str = "tool_apply@2";
    const NAME: &'static str = "tool_apply";
    const PERMISSION: &'static str = "ToolApplyRequest";
    const VERSION: u16 = 2;
}

impl UiEvent for ApplyRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ImportRequest {
    pub provider: Provider,
    pub value: String,
}

impl BinEvent for ImportRequest {
    const ID: &'static str = "tool_import@1";
    const NAME: &'static str = "tool_import";
    const PERMISSION: &'static str = "ToolImportRequest";
}

impl UiEvent for ImportRequest {}

#[vmux_api::contract(Default, Eq)]
#[derive(Message)]
pub struct McpDraftUpdateRequest {
    pub id: Option<String>,
    pub transport: Option<String>,
    pub target: Option<String>,
    pub args: Option<String>,
    pub bearer_token_env_var: Option<String>,
    pub oauth: Option<bool>,
}

impl BinEvent for McpDraftUpdateRequest {
    const ID: &'static str = "mcp_draft_update@2";
    const NAME: &'static str = "mcp_draft_update";
    const PERMISSION: &'static str = "McpDraftUpdateRequest";
    const VERSION: u16 = 2;
}

impl UiEvent for McpDraftUpdateRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct McpRegisterRequest {
    pub id: String,
    pub transport: String,
    pub target: String,
    pub args: String,
    pub bearer_token_env_var: String,
    pub oauth: bool,
}

impl BinEvent for McpRegisterRequest {
    const ID: &'static str = "mcp_register@2";
    const NAME: &'static str = "mcp_register";
    const PERMISSION: &'static str = "McpRegisterRequest";
    const VERSION: u16 = 2;
}

impl UiEvent for McpRegisterRequest {}

impl From<InstallRequest> for OperationKey {
    fn from(request: InstallRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Install,
            item_id: request.id,
        }
    }
}

impl From<UpdateRequest> for OperationKey {
    fn from(request: UpdateRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Update,
            item_id: request.id,
        }
    }
}

impl From<UninstallRequest> for OperationKey {
    fn from(request: UninstallRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Uninstall,
            item_id: request.id,
        }
    }
}

impl From<ForgetRequest> for OperationKey {
    fn from(request: ForgetRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Forget,
            item_id: request.id,
        }
    }
}

impl From<AdoptRequest> for OperationKey {
    fn from(request: AdoptRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Adopt,
            item_id: request.id,
        }
    }
}

impl From<LinkRequest> for OperationKey {
    fn from(request: LinkRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Link,
            item_id: request.id,
        }
    }
}

impl From<UnlinkRequest> for OperationKey {
    fn from(request: UnlinkRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Unlink,
            item_id: request.id,
        }
    }
}

impl From<ApplyRequest> for OperationKey {
    fn from(request: ApplyRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Apply,
            item_id: String::new(),
        }
    }
}

impl From<ImportRequest> for OperationKey {
    fn from(request: ImportRequest) -> Self {
        Self {
            provider: request.provider,
            kind: OperationKind::Import,
            item_id: String::new(),
        }
    }
}
