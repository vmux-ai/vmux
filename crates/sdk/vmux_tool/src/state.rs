pub use crate::requests::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, LinkRequest,
    McpDraftUpdateRequest, McpRegisterRequest, OpenRequest, ToolsConfirmExtensionRequest,
    ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest, ToolsSelectRequest,
    ToolsViewModeRequest, UninstallRequest, UnlinkRequest, UpdateRequest,
};

#[derive(Default)]
#[vmux_api::string_id]
pub struct Provider(pub String);

impl Provider {
    pub fn id(&self) -> &str {
        &self.0
    }

    pub fn is(&self, id: &str) -> bool {
        self.0 == id
    }
}

#[vmux_api::contract(Eq)]
pub struct ProviderMetadata {
    pub provider: Provider,
    pub title: String,
    pub title_message_id: String,
    pub route_title: String,
    pub route_title_message_id: String,
    pub short_label: String,
    pub route: String,
    pub rank: i32,
    pub thumbnails: bool,
    pub apply: bool,
    pub brewfile: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub enum Status {
    Available,
    Installed,
    Outdated,
    Missing,
    Conflict,
    Failed,
}

#[cfg(feature = "host")]
impl From<Status> for u8 {
    fn from(status: Status) -> Self {
        match status {
            Status::Outdated => 0,
            Status::Installed => 1,
            Status::Conflict => 2,
            Status::Failed => 3,
            Status::Missing => 4,
            Status::Available => 5,
        }
    }
}

#[vmux_api::contract(Copy, Eq, PartialOrd, Ord, Hash)]
pub enum OperationKind {
    Install,
    Update,
    Uninstall,
    Forget,
    Adopt,
    Link,
    Unlink,
    Apply,
    Import,
}

impl From<OperationKind> for &'static str {
    fn from(kind: OperationKind) -> Self {
        match kind {
            OperationKind::Install => "tool.install",
            OperationKind::Update => "tool.update",
            OperationKind::Uninstall => "tool.uninstall",
            OperationKind::Forget => "tool.forget",
            OperationKind::Adopt => "tool.adopt",
            OperationKind::Link => "tool.link",
            OperationKind::Unlink => "tool.unlink",
            OperationKind::Apply => "tool.apply",
            OperationKind::Import => "tool.import",
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct Item {
    pub provider: Provider,
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub version: Option<String>,
    pub detail: String,
    pub status: Status,
    pub managed: bool,
    pub operations: Vec<OperationKind>,
}

#[vmux_api::contract(Eq)]
pub struct Category {
    pub provider: Provider,
    pub items: Vec<Item>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ToolsSnapshot {
    pub loaded: bool,
    pub root: String,
    pub categories: Vec<Category>,
    pub providers: Vec<ProviderMetadata>,
    pub installed: u32,
    pub updates: u32,
    pub conflicts: u32,
    pub error: String,
}

#[cfg(all(feature = "host", not(target_os = "ios")))]
impl From<(Self, &crate::ToolsManifest)> for ToolsSnapshot {
    fn from((mut snapshot, committed): (Self, &crate::ToolsManifest)) -> Self {
        let mut installed = 0;
        let mut updates = 0;
        let mut conflicts = 0;
        for category in &mut snapshot.categories {
            for item in &mut category.items {
                match item.provider.id() {
                    "dotfiles" => {
                        item.managed = committed.dotfiles.packages.contains(&item.id);
                        if !item.managed {
                            item.operations
                                .retain(|operation| *operation != OperationKind::Unlink);
                        }
                    }
                    "mcp" => {
                        if !item.managed {
                            item.operations
                                .retain(|operation| *operation != OperationKind::Forget);
                        }
                    }
                    _ => {
                        item.managed =
                            committed
                                .packages
                                .get(item.provider.id())
                                .is_some_and(|packages| {
                                    packages.iter().any(|package| package == &item.id)
                                });
                        if item.managed {
                            item.operations
                                .retain(|operation| *operation != OperationKind::Adopt);
                        } else if matches!(item.status, Status::Installed | Status::Outdated)
                            && !item.operations.contains(&OperationKind::Adopt)
                        {
                            item.operations.insert(0, OperationKind::Adopt);
                        }
                    }
                }
                match item.status {
                    Status::Installed => installed += 1,
                    Status::Outdated => {
                        installed += 1;
                        updates += 1;
                    }
                    Status::Conflict => conflicts += 1,
                    _ => {}
                }
            }
        }
        snapshot.installed = installed;
        snapshot.updates = updates;
        snapshot.conflicts = conflicts;
        snapshot
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ToolsView {
    pub route: String,
    pub query: String,
    pub route_title: String,
    pub route_title_message_id: String,
    pub categories: Vec<Category>,
    pub visible_count: u32,
    pub apply_provider: Option<Provider>,
    pub show_brewfile: bool,
    pub mcp_config: String,
}

impl ToolsSnapshot {
    pub fn provider(&self, provider: &Provider) -> Option<&ProviderMetadata> {
        self.providers
            .iter()
            .find(|metadata| &metadata.provider == provider)
    }
}

#[vmux_api::contract(Eq, PartialOrd, Ord, Hash)]
pub struct OperationKey {
    pub provider: Provider,
    pub kind: OperationKind,
    pub item_id: String,
}

impl OperationKey {
    pub fn new(provider: Provider, kind: OperationKind, item_id: impl Into<String>) -> Self {
        Self {
            provider,
            kind,
            item_id: item_id.into(),
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct OperationNotice {
    pub operation: OperationKey,
    pub success: bool,
    pub message: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct McpDraftState {
    pub id: String,
    pub transport: String,
    pub target: String,
    pub args: String,
    pub bearer_token_env_var: String,
    pub oauth: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct SelectionKey {
    pub provider: Provider,
    pub id: String,
}

#[vmux_api::ui_state(Default, Eq, version = 12)]
pub struct ToolsUiState {
    pub snapshot: ToolsSnapshot,
    pub view: ToolsView,
    pub pending: Vec<OperationKey>,
    pub notice: Option<OperationNotice>,
    pub mcp_draft: McpDraftState,
    pub grid_view: bool,
    pub selected: Option<SelectionKey>,
    pub confirm_extension: Option<String>,
}
