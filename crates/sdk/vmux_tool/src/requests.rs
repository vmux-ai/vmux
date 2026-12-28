use bevy_ecs::prelude::Message;
use vmux_api::{BinEvent, UiEvent};

use crate::state::{ToolOperationKey, ToolOperationKind, ToolProvider, ToolSelectionKey};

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
pub struct ToolOpenRequest {
    pub path: String,
}

impl BinEvent for ToolOpenRequest {
    const ID: &'static str = "tool_open@1";
    const NAME: &'static str = "tool_open";
    const PERMISSION: &'static str = "ToolOpenRequest";
}

impl UiEvent for ToolOpenRequest {}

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
    pub selection: Option<ToolSelectionKey>,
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
pub struct ToolInstallRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolInstallRequest {
    const ID: &'static str = "tool_install@1";
    const NAME: &'static str = "tool_install";
    const PERMISSION: &'static str = "ToolInstallRequest";
}

impl UiEvent for ToolInstallRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolUpdateRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolUpdateRequest {
    const ID: &'static str = "tool_update@1";
    const NAME: &'static str = "tool_update";
    const PERMISSION: &'static str = "ToolUpdateRequest";
}

impl UiEvent for ToolUpdateRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolUninstallRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolUninstallRequest {
    const ID: &'static str = "tool_uninstall@1";
    const NAME: &'static str = "tool_uninstall";
    const PERMISSION: &'static str = "ToolUninstallRequest";
}

impl UiEvent for ToolUninstallRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolForgetRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolForgetRequest {
    const ID: &'static str = "tool_forget@1";
    const NAME: &'static str = "tool_forget";
    const PERMISSION: &'static str = "ToolForgetRequest";
}

impl UiEvent for ToolForgetRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolAdoptRequest {
    pub provider: ToolProvider,
    pub id: String,
    pub value: String,
}

impl BinEvent for ToolAdoptRequest {
    const ID: &'static str = "tool_adopt@1";
    const NAME: &'static str = "tool_adopt";
    const PERMISSION: &'static str = "ToolAdoptRequest";
}

impl UiEvent for ToolAdoptRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolLinkRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolLinkRequest {
    const ID: &'static str = "tool_link@1";
    const NAME: &'static str = "tool_link";
    const PERMISSION: &'static str = "ToolLinkRequest";
}

impl UiEvent for ToolLinkRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolUnlinkRequest {
    pub provider: ToolProvider,
    pub id: String,
}

impl BinEvent for ToolUnlinkRequest {
    const ID: &'static str = "tool_unlink@1";
    const NAME: &'static str = "tool_unlink";
    const PERMISSION: &'static str = "ToolUnlinkRequest";
}

impl UiEvent for ToolUnlinkRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct ToolApplyRequest {
    pub provider: ToolProvider,
}

impl BinEvent for ToolApplyRequest {
    const ID: &'static str = "tool_apply@2";
    const NAME: &'static str = "tool_apply";
    const PERMISSION: &'static str = "ToolApplyRequest";
    const VERSION: u16 = 2;
}

impl UiEvent for ToolApplyRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ToolImportRequest {
    pub provider: ToolProvider,
    pub value: String,
}

impl BinEvent for ToolImportRequest {
    const ID: &'static str = "tool_import@1";
    const NAME: &'static str = "tool_import";
    const PERMISSION: &'static str = "ToolImportRequest";
}

impl UiEvent for ToolImportRequest {}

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

impl From<ToolInstallRequest> for ToolOperationKey {
    fn from(request: ToolInstallRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Install, request.id)
    }
}

impl From<ToolUpdateRequest> for ToolOperationKey {
    fn from(request: ToolUpdateRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Update, request.id)
    }
}

impl From<ToolUninstallRequest> for ToolOperationKey {
    fn from(request: ToolUninstallRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Uninstall, request.id)
    }
}

impl From<ToolForgetRequest> for ToolOperationKey {
    fn from(request: ToolForgetRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Forget, request.id)
    }
}

impl From<ToolAdoptRequest> for ToolOperationKey {
    fn from(request: ToolAdoptRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Adopt, request.id)
    }
}

impl From<ToolLinkRequest> for ToolOperationKey {
    fn from(request: ToolLinkRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Link, request.id)
    }
}

impl From<ToolUnlinkRequest> for ToolOperationKey {
    fn from(request: ToolUnlinkRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Unlink, request.id)
    }
}

impl From<ToolApplyRequest> for ToolOperationKey {
    fn from(request: ToolApplyRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Apply, "")
    }
}

impl From<ToolImportRequest> for ToolOperationKey {
    fn from(request: ToolImportRequest) -> Self {
        Self::new(request.provider, ToolOperationKind::Import, "")
    }
}
